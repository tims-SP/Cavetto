//! Spec: docs/specs/dev-runtime-control-plane.md.
//! Shared wire checks for storage selections. No filesystem or target access.

use std::collections::HashSet;

/// Check an application ID used in a storage control request.
///
/// # Errors
/// Rejects IDs outside the bundled and packaged application ID syntax.
pub fn validate_storage_app(app: &str) -> Result<(), &'static str> {
    const MAX_APP_BYTES: usize = 128;
    if app.is_empty()
        || app.len() > MAX_APP_BYTES
        || !app.as_bytes()[0].is_ascii_alphanumeric()
        || !app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("invalid app id");
    }
    Ok(())
}

/// Check every literal Home path in wire order, without normalizing the selection.
///
/// # Errors
/// Rejects the first invalid or repeated path. An empty list stays valid.
pub fn validate_home_export_paths(paths: &[String]) -> Result<(), &'static str> {
    // Home exports publish one file at a time. Reject aliases before
    // trimming or Path::components could collapse them onto another file.
    let mut seen = HashSet::new();
    for path in paths {
        if !valid_home_path(path) {
            return Err("expected a relative Cavetto Home file path");
        }
        if !seen.insert(path) {
            return Err("duplicate Cavetto Home file path");
        }
    }
    Ok(())
}

fn valid_home_path(path: &str) -> bool {
    // Keep the depth bound of cavetto-core::storage::validate_relative_home_path.
    const MAX_HOME_DEPTH: usize = 6;
    path == path.trim()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').enumerate().all(|(i, part)| {
            i < MAX_HOME_DEPTH
                && !part.trim().is_empty()
                && !part.starts_with('.')
                && !matches!(part.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_paths_report_the_first_error_in_selection_order() {
        let mut paths = ["note", "note", "second/"].map(String::from);
        assert_eq!(
            validate_home_export_paths(&paths),
            Err("duplicate Cavetto Home file path")
        );
        paths.swap(1, 2);
        assert_eq!(
            validate_home_export_paths(&paths),
            Err("expected a relative Cavetto Home file path")
        );
    }
}
